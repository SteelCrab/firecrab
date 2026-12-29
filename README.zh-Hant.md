<p align="center">
  <a href="https://firecrab.dev/zh-Hant/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>電腦裡的小小 Linux</strong><br>
  選好 Linux 就能啟動。弄壞了，刪掉再建一個就好。你的電腦還是原來的樣子。
</p>

<p align="center">
  <a href="https://github.com/SteelCrab/firecrab/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/SteelCrab/firecrab?color=e5432d"></a>
  <img alt="支援平台" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-22211d">
  <a href="LICENSE"><img alt="授權條款" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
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
  <a href="https://firecrab.dev/zh-Hant/"><img src="assets/readme/firecrab.en.gif" width="880" alt="選擇 Linux、開啟終端機、啟動應用程式和容器，再把工作交給沙盒裡的 AI 代理程式"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/zh-Hant/">官網</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">下載</a> ·
  <a href="https://firecrab.dev/en/docs/">說明文件（英文）</a> ·
  <a href="CHANGELOG.md">更新紀錄</a>
</p>

## 可以做什麼

- **選好就能用**。Firecrab 會幫你設定名稱、CPU 和記憶體。輸入幾個字，就能看到符合的映像檔和圖示。
- **真正的 Linux**。每個沙盒都是一台有獨立核心的小電腦。一個沙盒出了問題，其他沙盒照常運作。
- **之後也能改**。你可以編輯沙盒的名稱、CPU、記憶體、磁碟、網路和連接埠，也能幫沙盒挑個圖示。
- **在 Mac、Windows 和 Linux 上，用法都一樣**。同一套應用程式、同一組指令，執行的也是同樣的 Linux。Windows 版和 Linux 版應用程式目前仍是預覽版。
- **Linux 應用程式也有自己的視窗**。按一下沙盒裡的應用程式，螢幕上就會開啟一個視窗。
- **應用程式內建終端機**。在分頁中開啟沙盒，不需要其他終端機應用程式。
- **按一下就能啟動容器**。Docker Hub 的映像檔可以直接用。啟動後，用 localhost 位址就能開啟。
- **AI 在沙盒裡工作**。登入 Codex、Claude、Cursor、GitHub Copilot 或其他供應商的帳號。在對話中選擇模型。你可以和代理程式同時使用同一個沙盒。代理程式能做什麼，由你決定。
- **SSH 金鑰**。在應用程式中建立金鑰，用來[連線至沙盒](public-docs/guides/ssh-keys.md)，或從沙盒連線至 GitHub。
- **在應用程式中更新**。Firecrab 會通知你有新版本。選擇「更新」後才會安裝。每個新功能都有一段簡短的示範影片。
- **檔案留在沙盒外**。沙盒看不到你的照片、文件和密碼。就算刪掉沙盒，檔案也都還在。
- **視窗、終端機、瀏覽器，任你選**。在哪個介面都能看到同一組沙盒。透過 SSH 連上伺服器時，可以用終端機介面。
- **連線方式一目瞭然**。應用程式裡的動畫會顯示網路和儲存空間是怎麼連接的。

應用程式也支援排程、網路和磁碟區。每個指令都有簡短的教學影片。介面提供 18 種語言。

## 下載

| 電腦 | 系統需求 | 檔案 |
| --- | --- | --- |
| **Mac** | Apple M3 或更新的晶片，macOS 15 或更新版本 | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux（預覽版）** | x86_64 或 arm64，可存取 `/dev/kvm`。Debian 12、Ubuntu 24.04、Fedora 40 或更新版本 | [`.deb` 或 `.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows（預覽版）** | Intel 或 AMD（x64），WSL2，硬體虛擬化 | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

第一次啟動時，應用程式會檢查電腦是否符合需求。請用 [`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS) 核對下載的檔案。

> [!NOTE]
> Apple 尚未檢查這個版本，因此 macOS 會阻擋第一次啟動。請先試著開啟一次 Firecrab，再前往「**系統設定**」>「**隱私權與安全性**」，按一下「**強制打開**」。

## 第一個沙盒

沙盒是在你電腦裡運作的小型 Linux 主機。

1. 開啟 **Firecrab**，選擇「**開始設定**」。
2. 按一下「**沙盒**」旁的 <kbd>+</kbd>，選擇一個 Linux 發行版。
3. 選擇「**建立並啟動**」。
4. 選擇「**開啟終端機**」。現在就能使用 Linux 了。

[入門導覽](https://firecrab.dev/en/docs/start)會帶你一步步操作，也會介紹怎麼使用 Linux 應用程式、容器和 AI。

## 從終端機操作

在 Mac 上，一行指令就能開啟 Ubuntu 的命令殼層。第一次執行時，Firecrab 會幫你建立沙盒。

```sh
firecrab shell
```

`--` 後面的內容會當成一個指令，在沙盒裡執行。

```sh
firecrab shell -- uname -a
```

請參閱[命令殼層指南](public-docs/guides/shell.md)和[所有指令](public-docs/reference/cli.md)。

## 在 Linux 伺服器上使用

不安裝應用程式也能使用命令列工具和服務。這兩項都不是預覽版。伺服器需要 systemd 和 `/dev/kvm`。請以一般使用者身分執行安裝程式，不要加上 `sudo`。

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

開啟 Firecrab 應用程式或執行 `firecrab-ui --web`。如要部署容器映像檔，請參閱 [MicroService 指南](public-docs/guides/microservices.md)。執行 `sudo firecrab update --apply` 即可更新。

另請參閱[安裝](public-docs/getting-started/installation.md)、[Firecrab 應用程式](public-docs/getting-started/desktop.md)、[維運](public-docs/guides/operations.md)和 [REST API](public-docs/reference/api.md)。

## 運作方式

每個沙盒都是一台 [Firecracker](https://firecracker-microvm.github.io/) microVM，有自己的核心和磁碟。在 Linux 上，Firecrab 直接使用 KVM。在 macOS 和 Windows 上，Firecrab 會管理一個精簡的 Debian 系統，並在裡面啟動沙盒。

![在 Linux 上直接執行 Firecrab，在 macOS 和 Windows 上則透過受管理的 Debian 系統執行。](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>Linux、Apple 和 Debian 的標誌來自 simple-icons（CC0）。齒輪圖示來自 Lucide（ISC）。所有標誌和商標均歸各自的權利人所有。</sub>

詳情請參閱[架構指南](public-docs/reference/architecture.md)。

## 已知限制

- Linux 版和 Windows 版應用程式仍是預覽版。這次發行的 Windows 應用程式和 Linux 版視窗尚未在實體電腦上測試。
- 你的電腦和沙盒之間還不能共用資料夾。
- Linux 應用程式會在各自的視窗中開啟。需要 X11 的應用程式無法開啟。
- Antigravity、Cursor 和 Kimi 的代理程式無法在 Alpine 中執行。
- 有些 AI 代理程式會直接讀取檔案或執行指令，不會先詢問。應用程式的「權限」頁面會標示這些操作。
- `firecrab shell` 只能在 macOS 上使用，也只能建立 Ubuntu 沙盒。

[查看所有已知限制](https://firecrab.dev/en/docs/known-limits)

## 說明文件（英文）

| | |
| --- | --- |
| [入門導覽](https://firecrab.dev/en/docs/start) | 從安裝到第一次開啟終端機 |
| [指令](https://firecrab.dev/en/docs/commands) | 常用指令和教學影片 |
| [沙盒內部結構](https://firecrab.dev/en/docs/sandbox) | 沙盒、核心、網路和儲存空間 |
| [AI 的權限範圍](https://firecrab.dev/en/docs/ai) | 代理程式在沙盒裡可以做什麼 |
| [伺服器和 API 指南](public-docs/README.md) | 安裝、維運和疑難排解（英文） |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | 關於原始碼的問題 |

## 參與開發

歡迎回報問題、撰寫文件或貢獻程式碼。[CONTRIBUTING.md](CONTRIBUTING.md) 介紹如何從原始碼執行 Firecrab，以及如何測試修改後的程式。

Firecrab 是免費的開放原始碼軟體，採用 [Apache License 2.0](LICENSE) 授權。
