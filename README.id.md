<p align="center">
  <a href="https://firecrab.dev/id/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>Linux kecil di dalam komputer Anda</strong><br>
  Pilih Linux dan sistemnya menyala. Kalau rusak, hapus lalu buat lagi. Komputer Anda tetap seperti semula.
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
  <a href="https://firecrab.dev/id/"><img src="assets/readme/firecrab.en.gif" width="880" alt="Video: pilih Linux, buka terminalnya, jalankan aplikasi dan kontainer, lalu beri tugas kepada AI di dalam sandbox"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/id/">Situs web</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">Unduh</a> ·
  <a href="https://firecrab.dev/id/docs/">Dokumentasi</a> ·
  <a href="CHANGELOG.md">Catatan perubahan</a>
</p>

## Yang bisa dilakukan

- **Tinggal pilih.** Firecrab mengatur nama, jumlah CPU, dan memori. Ketik beberapa huruf untuk melihat image yang cocok beserta ikonnya.
- **Linux sungguhan.** Sandbox adalah komputer kecil dengan kernel sendiri. Jika satu sandbox rusak, yang lain tetap berjalan.
- **Sama di Mac, Windows, dan Linux.** Aplikasi, perintah, dan Linux yang Anda pakai sama. Versi Windows dan Linux masih dalam tahap pratinjau.
- **Aplikasi Linux di jendela biasa.** Klik aplikasi di dalam sandbox. Aplikasi itu akan terbuka di jendela tersendiri di layar Anda.
- **Jalankan kontainer dengan sekali klik.** Langsung gunakan image dari Docker Hub tanpa mengubahnya. Setelah kontainer berjalan, buka alamatnya di localhost.
- **AI bekerja di dalam sandbox.** Beri tugas kepada Codex atau Claude. Anda menentukan apa yang boleh dilakukan. Untuk tindakan lain, agen akan meminta izin dulu.
- **File Anda tetap di luar.** Sandbox tidak bisa melihat foto, dokumen, atau kata sandi Anda. Meskipun sandbox dihapus, semuanya tetap di tempatnya.
- **Jendela, terminal, atau peramban.** Lihat sandbox yang sama di tampilan pilihan Anda. Jika terhubung ke server lewat SSH, gunakan terminal.
- **Lihat cara kerjanya.** Animasi di aplikasi memperlihatkan bagaimana jaringan dan penyimpanan saling terhubung.

Aplikasi ini juga punya jadwal, jaringan, volume, dan video singkat untuk setiap perintah. Tersedia dalam 18 bahasa.

## Unduh

| Komputer | Yang diperlukan | Berkas |
| --- | --- | --- |
| **Mac** | Apple M3 atau lebih baru, macOS 15 atau lebih baru | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux (pratinjau)** | x86_64 atau arm64 dengan `/dev/kvm`. Debian 12, Ubuntu 24.04, Fedora 40 atau lebih baru | [`.deb` atau `.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows (pratinjau)** | Intel atau AMD (x64), WSL2, virtualisasi perangkat keras | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

Saat pertama kali dibuka, aplikasi memeriksa apakah komputer Anda kompatibel. Cocokkan berkas yang diunduh dengan [`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS).

> [!NOTE]
> Aplikasi ini belum diperiksa oleh Apple, jadi macOS memblokirnya saat pertama kali dibuka. Coba buka Firecrab satu kali. Lalu buka **Pengaturan Sistem** > **Privasi & Keamanan** dan pilih **Tetap Buka**.

## Sandbox pertama Anda

Sandbox adalah komputer Linux kecil yang berjalan di dalam komputer Anda.

1. Buka **Firecrab**, lalu pilih **Mulai penyiapan**.
2. Pilih <kbd>+</kbd> di samping **Daftar sandbox**, lalu pilih Linux.
3. Pilih **Buat dan nyalakan**.
4. Pilih **Buka terminal**. Anda sudah berada di dalam Linux.

[Langkah pertama](https://firecrab.dev/id/docs/start) menjelaskan setiap langkah. Dokumentasi juga membahas aplikasi Linux, kontainer, dan AI.

## Dari terminal

Di Mac, satu perintah membuka shell Ubuntu. Saat pertama kali dijalankan, perintah ini membuatkan sandbox untuk Anda.

```sh
firecrab shell
```

Perintah setelah `--` dijalankan satu kali di dalam sandbox:

```sh
firecrab shell -- uname -a
```

Lihat juga [panduan shell](public-docs/guides/shell.md) dan [semua perintah](public-docs/reference/cli.md).

## Di server Linux

Perintah dan layanannya bisa dipakai tanpa aplikasi. Bagian ini bukan pratinjau. Server memerlukan systemd dan `/dev/kvm`. Jalankan penginstal sebagai pengguna biasa, tanpa `sudo`.

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

Setelah itu, buka dasbor di `http://127.0.0.1:5523/`. Di sana Anda bisa membuat microVM, jaringan, dan image, serta [menjalankan image kontainer sebagai layanan](public-docs/guides/microservices.md). Pasang versi baru dengan `sudo firecrab update --apply`.

Selengkapnya: [instalasi](public-docs/getting-started/installation.md), [dasbor](public-docs/guides/dashboard.md), [operasional](public-docs/guides/operations.md), [REST API](public-docs/reference/api.md).

## Cara kerjanya

Setiap sandbox adalah microVM [Firecracker](https://firecracker-microvm.github.io/) dengan kernel dan disk sendiri. Di Linux, Firecrab langsung memakai KVM. Di macOS dan Windows, Firecrab mengelola sebuah Debian kecil dan menyalakan sandbox di dalamnya.

![Linux menjalankan Firecrab secara langsung. macOS dan Windows menjalankannya di dalam Debian yang dikelola.](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>Logo: Linux, Apple, dan Debian dari simple-icons (CC0). Ikon roda gigi dari Lucide (ISC). Semua logo dan merek dagang adalah milik pemiliknya masing-masing.</sub>

Penjelasan lengkapnya ada di [panduan arsitektur](public-docs/reference/architecture.md).

## Batasan yang diketahui

- Aplikasi untuk Linux dan Windows masih dalam tahap pratinjau. Untuk rilis ini, aplikasi Windows dan jendela di Linux belum diuji di komputer fisik.
- Komputer Anda dan sandbox belum bisa berbagi folder.
- Program Linux yang memerlukan X11 tidak bisa dibuka. Metode input, misalnya untuk bahasa Korea, Jepang, dan Tionghoa, juga belum berfungsi di jendela aplikasi Linux.
- `firecrab shell` hanya berfungsi di macOS dan hanya membuat sandbox Ubuntu.

[Lihat semua batasan](https://firecrab.dev/id/docs/known-limits)

## Dokumentasi

| | |
| --- | --- |
| [Langkah pertama](https://firecrab.dev/id/docs/start) | Dari instalasi hingga terminal pertama |
| [Perintah](https://firecrab.dev/id/docs/commands) | Perintah yang sering dipakai beserta videonya |
| [Isi sandbox](https://firecrab.dev/id/docs/sandbox) | Sandbox, kernel, jaringan, dan penyimpanan |
| [Izin AI](https://firecrab.dev/id/docs/ai) | Yang boleh dilakukan AI di dalam sandbox |
| [Panduan server dan API](public-docs/README.md) | Instalasi, operasional, pemecahan masalah (bahasa Inggris) |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | Pertanyaan tentang kode sumber |

## Ikut berkontribusi

Laporan masalah, dokumentasi, dan kode semuanya kami sambut. [CONTRIBUTING.md](CONTRIBUTING.md) menjelaskan cara menjalankan Firecrab dari kode sumber dan cara mengujinya.

Firecrab adalah perangkat lunak gratis dan sumber terbuka dengan [Apache License 2.0](LICENSE).
