<p align="center">
  <a href="https://firecrab.dev/vi/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>Một máy Linux nhỏ ngay trong máy tính của bạn</strong><br>
  Chọn một bản Linux, Firecrab sẽ khởi động ngay bản đó. Nếu có trục trặc, cứ xóa sandbox rồi tạo lại. Máy tính của bạn vẫn như cũ.
</p>

<p align="center">
  <a href="https://github.com/SteelCrab/firecrab/releases/latest"><img alt="Bản phát hành" src="https://img.shields.io/github/v/release/SteelCrab/firecrab?color=e5432d"></a>
  <img alt="Nền tảng" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-22211d">
  <a href="LICENSE"><img alt="Giấy phép" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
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
  <a href="https://firecrab.dev/vi/"><img src="assets/readme/firecrab.en.gif" width="880" alt="Chọn một bản Linux, mở terminal, khởi động ứng dụng và vùng chứa, rồi giao việc cho tác nhân AI trong sandbox"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/vi/">Trang chủ</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">Tải xuống</a> ·
  <a href="https://firecrab.dev/en/docs/">Tài liệu (tiếng Anh)</a> ·
  <a href="CHANGELOG.md">Lịch sử thay đổi</a>
</p>

## Firecrab làm được gì?

- **Chỉ cần chọn.** Firecrab đặt sẵn tên, số CPU và dung lượng bộ nhớ. Gõ vài chữ để xem các image phù hợp kèm biểu tượng.
- **Linux thực thụ.** Mỗi sandbox là một máy tính nhỏ có nhân hệ điều hành riêng. Một sandbox gặp sự cố thì các sandbox khác vẫn chạy bình thường.
- **Có thể sửa sau.** Đổi tên, số CPU, dung lượng bộ nhớ, dung lượng đĩa, mạng và cổng của sandbox. Bạn cũng có thể chọn biểu tượng cho sandbox.
- **Dùng như nhau trên Mac, Windows và Linux.** Cùng một ứng dụng, cùng bộ lệnh và cùng một bản Linux. Ứng dụng cho Windows và Linux hiện vẫn là bản xem trước.
- **Ứng dụng Linux mở trong cửa sổ riêng.** Nhấp vào ứng dụng trong sandbox, ứng dụng sẽ mở ra ngay trên màn hình.
- **Terminal ngay trong ứng dụng.** Mở sandbox trong một thẻ. Không cần ứng dụng terminal riêng.
- **Một lần nhấp để khởi động vùng chứa.** Có thể dùng ngay image từ Docker Hub mà không cần chỉnh sửa. Khi vùng chứa đã chạy, hãy mở địa chỉ localhost của vùng chứa đó.
- **AI làm việc trong sandbox.** Đăng nhập bằng tài khoản của Codex, Claude, Cursor, GitHub Copilot hoặc nhà cung cấp khác. Chọn mô hình trong cuộc trò chuyện. Bạn vẫn có thể dùng sandbox đó khi tác nhân đang làm việc. Bạn quyết định tác nhân được phép làm gì.
- **Khóa SSH.** Tạo khóa trong ứng dụng để [kết nối với sandbox](public-docs/guides/ssh-keys.md) hoặc để kết nối từ sandbox đến GitHub.
- **Cập nhật trong ứng dụng.** Firecrab báo có phiên bản mới và cài đặt phiên bản đó khi bạn chọn “Cập nhật”. Mỗi tính năng mới đều có một video giới thiệu ngắn.
- **Tệp vẫn ở bên ngoài.** Sandbox không thấy ảnh, tài liệu hay mật khẩu của bạn. Xóa sandbox thì mọi thứ vẫn còn nguyên.
- **Cửa sổ, terminal hoặc trình duyệt.** Dù chọn giao diện nào, bạn cũng thấy cùng một nhóm sandbox. Khi kết nối với máy chủ qua SSH, hãy dùng giao diện trong terminal.
- **Xem các kết nối.** Hình động trong ứng dụng cho thấy mạng và hệ thống lưu trữ kết nối với nhau ra sao.

Ứng dụng còn cho phép đặt lịch, quản lý mạng và ổ đĩa. Mỗi lệnh đều có video ngắn hướng dẫn sử dụng. Ứng dụng hỗ trợ 18 ngôn ngữ.

## Tải xuống

| Máy tính | Yêu cầu | Tệp |
| --- | --- | --- |
| **Mac** | Apple M3 trở lên, macOS 15 trở lên | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux (bản xem trước)** | x86_64 hoặc arm64 có quyền truy cập `/dev/kvm`. Debian 12, Ubuntu 24.04, Fedora 40 trở lên | [`.deb` hoặc `.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows (bản xem trước)** | Intel hoặc AMD (x64), WSL2 và ảo hóa phần cứng | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

Khi mở lần đầu, Firecrab sẽ kiểm tra xem máy tính có đáp ứng yêu cầu không. Hãy đối chiếu mã kiểm tra của tệp đã tải xuống với mã trong [`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS).

> [!NOTE]
> Apple chưa kiểm tra bản này nên macOS sẽ chặn lần mở đầu tiên. Hãy thử mở Firecrab một lần. Sau đó vào **Cài đặt hệ thống** > **Quyền riêng tư & Bảo mật** và chọn **Vẫn mở**.

## Sandbox đầu tiên

Sandbox là một máy tính Linux nhỏ chạy bên trong máy tính của bạn.

1. Mở **Firecrab** và chọn **Bắt đầu**.
2. Nhấp vào dấu <kbd>+</kbd> bên cạnh **Các sandbox** rồi chọn một bản Linux.
3. Chọn **Tạo và bật**.
4. Chọn **Mở terminal**. Giờ bạn đã ở trong Linux.

Hướng dẫn [Các bước đầu tiên](https://firecrab.dev/en/docs/start) giải thích từng bước thiết lập và cách dùng ứng dụng Linux, vùng chứa và AI.

## Từ terminal

Trên Mac, chỉ cần một lệnh để mở shell của Ubuntu. Lần đầu chạy lệnh, Firecrab sẽ tạo sẵn sandbox.

```sh
firecrab shell
```

Mọi nội dung sau `--` sẽ chạy trong sandbox dưới dạng một lệnh duy nhất.

```sh
firecrab shell -- uname -a
```

Xem [hướng dẫn về shell](public-docs/guides/shell.md) và [danh sách tất cả các lệnh](public-docs/reference/cli.md).

## Trên máy chủ Linux

Lệnh và dịch vụ chạy được mà không cần ứng dụng. Cả hai đều không phải là bản xem trước. Máy chủ cần có systemd và quyền truy cập `/dev/kvm`. Chạy trình cài đặt bằng tài khoản người dùng thông thường, không dùng `sudo`.

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

Sau đó, mở bảng điều khiển tại `http://127.0.0.1:5523/`. Tại đây, bạn có thể tạo microVM, mạng và image, cũng như [triển khai image vùng chứa dưới dạng dịch vụ](public-docs/guides/microservices.md). Để cài đặt phiên bản mới, chạy `sudo firecrab update --apply`.

Xem thêm hướng dẫn về [cài đặt](public-docs/getting-started/installation.md), [bảng điều khiển](public-docs/guides/dashboard.md), [vận hành](public-docs/guides/operations.md) và [REST API](public-docs/reference/api.md).

## Cách hoạt động

Mỗi sandbox là một microVM của [Firecracker](https://firecracker-microvm.github.io/), có nhân hệ điều hành và đĩa riêng. Trên Linux, Firecrab dùng trực tiếp KVM. Trên macOS và Windows, Firecrab quản lý một hệ thống Debian gọn nhẹ và khởi động các sandbox bên trong đó.

![Firecrab chạy trực tiếp trên Linux. Trên macOS và Windows, Firecrab chạy trong một hệ thống Debian do chính Firecrab quản lý.](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>Logo Linux, Apple và Debian lấy từ simple-icons (CC0). Biểu tượng bánh răng lấy từ Lucide (ISC). Mọi logo và nhãn hiệu đều thuộc về chủ sở hữu tương ứng.</sub>

Xem chi tiết trong [tài liệu kiến trúc](public-docs/reference/architecture.md).

## Các giới hạn đã biết

- Ứng dụng cho Linux và Windows hiện vẫn là bản xem trước. Ở phiên bản này, ứng dụng cho Windows và cửa sổ của bản Linux chưa được thử nghiệm trên máy tính thật.
- Hiện chưa thể dùng chung thư mục giữa máy tính và sandbox.
- Mỗi ứng dụng Linux mở trong một cửa sổ riêng. Các ứng dụng cần X11 không mở được.
- Không thể chạy tác nhân của Antigravity, Cursor và Kimi trên Alpine.
- Một số tác nhân AI đọc tệp hoặc chạy lệnh mà không hỏi trước. Trong mục “Quyền” của ứng dụng, các thao tác này có dấu chấm bên cạnh.
- `firecrab shell` chỉ chạy trên macOS và chỉ tạo sandbox Ubuntu.

[Xem tất cả các giới hạn đã biết](https://firecrab.dev/en/docs/known-limits)

## Tài liệu (tiếng Anh)

| | |
| --- | --- |
| [Các bước đầu tiên](https://firecrab.dev/en/docs/start) | Từ lúc cài đặt đến khi mở terminal lần đầu |
| [Lệnh](https://firecrab.dev/en/docs/commands) | Các lệnh thường dùng và video hướng dẫn |
| [Bên trong sandbox](https://firecrab.dev/en/docs/sandbox) | Sandbox, nhân hệ điều hành, mạng và lưu trữ |
| [AI và các giới hạn](https://firecrab.dev/en/docs/ai) | Những việc tác nhân được phép làm trong sandbox |
| [Hướng dẫn về máy chủ và API](public-docs/README.md) | Cài đặt, vận hành và khắc phục sự cố (tiếng Anh) |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | Câu hỏi về mã nguồn |

## Cách đóng góp

Bạn có thể báo lỗi, bổ sung tài liệu hoặc đóng góp mã nguồn. Tệp [CONTRIBUTING.md](CONTRIBUTING.md) hướng dẫn cách chạy Firecrab từ mã nguồn và kiểm thử các thay đổi.

Firecrab là phần mềm mã nguồn mở miễn phí, được phân phối theo giấy phép [Apache License 2.0](LICENSE).
