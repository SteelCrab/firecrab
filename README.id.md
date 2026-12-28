<p align="center">
  <a href="https://firecrab.dev/id/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>Linux kecil di dalam komputer Anda</strong><br>
  Pilih distribusi Linux dan sistemnya langsung berjalan. Kalau ada masalah, hapus sandbox dan buat yang baru. Komputer Anda tetap seperti semula.
</p>

<p align="center">
  <a href="https://github.com/SteelCrab/firecrab/releases/latest"><img alt="Rilis terbaru" src="https://img.shields.io/github/v/release/SteelCrab/firecrab?color=e5432d"></a>
  <img alt="Sistem yang didukung" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-22211d">
  <a href="LICENSE"><img alt="Lisensi" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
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
  <a href="https://firecrab.dev/id/"><img src="assets/readme/firecrab.en.gif" width="880" alt="Pilih distribusi Linux, buka terminal, jalankan aplikasi dan kontainer, lalu beri tugas kepada agen AI di dalam sandbox"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/id/">Situs web</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">Unduh</a> ·
  <a href="https://firecrab.dev/id/docs/">Dokumentasi</a> ·
  <a href="CHANGELOG.md">Catatan perubahan</a>
</p>

## Apa yang bisa Anda lakukan?

- **Tinggal pilih.** Firecrab mengatur nama, jumlah CPU, dan memori. Ketik beberapa huruf untuk melihat image yang cocok beserta ikonnya.
- **Linux sungguhan.** Sandbox adalah komputer kecil dengan kernel sendiri. Jika satu sandbox rusak, yang lain tetap berjalan.
- **Bisa diubah nanti.** Ubah nama, jumlah CPU, memori, ukuran disk, jaringan, dan port sandbox. Anda juga bisa memilih ikonnya.
- **Sama di Mac, Windows, dan Linux.** Aplikasi, perintah, dan Linux yang Anda pakai sama. Versi Windows dan Linux masih dalam tahap pratinjau.
- **Aplikasi Linux di jendela biasa.** Klik aplikasi di dalam sandbox. Aplikasi itu akan terbuka di jendela tersendiri di layar Anda.
- **Terminal di dalam aplikasi.** Buka sandbox di sebuah tab. Anda tidak perlu aplikasi terminal lain.
- **Jalankan kontainer dengan sekali klik.** Gunakan image dari Docker Hub tanpa mengubahnya. Setelah kontainer berjalan, buka alamatnya di localhost.
- **AI bekerja di dalam sandbox.** Masuk ke akun Codex, Claude, Cursor, GitHub Copilot, atau penyedia lain. Pilih model AI di obrolan. Anda tetap bisa menggunakan sandbox yang sama saat agen bekerja. Anda menentukan apa yang boleh dilakukan agen.
- **Kunci SSH.** Buat kunci di aplikasi untuk [terhubung ke sandbox](public-docs/guides/ssh-keys.md) atau untuk terhubung ke GitHub dari sandbox.
- **Pembaruan di dalam aplikasi.** Firecrab memberi tahu Anda jika ada versi baru dan menginstalnya saat Anda memilih “Perbarui”. Setiap fitur baru ditampilkan dalam video singkat.
- **File Anda tetap di luar.** Sandbox tidak bisa melihat foto, dokumen, atau kata sandi Anda. Meskipun sandbox dihapus, semuanya tetap di tempatnya.
- **Jendela, terminal, atau peramban.** Lihat sandbox yang sama di tampilan pilihan Anda. Jika terhubung ke server lewat SSH, gunakan tampilan terminal.
- **Lihat cara kerjanya.** Animasi di aplikasi memperlihatkan bagaimana jaringan dan penyimpanan saling terhubung.

Anda juga bisa mengatur jadwal, jaringan, dan volume. Video singkat untuk tiap perintah menunjukkan cara menggunakannya. Aplikasi ini tersedia dalam 18 bahasa.

## Unduh

| Komputer | Persyaratan | File |
| --- | --- | --- |
| **Mac** | Apple M3 atau lebih baru, macOS 15 atau lebih baru | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux (pratinjau)** | x86_64 atau arm64 dengan `/dev/kvm`. Debian 12, Ubuntu 24.04, Fedora 40 atau lebih baru | [`.deb` atau `.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows (pratinjau)** | Intel atau AMD (x64), WSL2, virtualisasi perangkat keras | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

Saat pertama kali dibuka, aplikasi memeriksa apakah komputer Anda kompatibel. Periksa file yang Anda unduh dengan [`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS).

> [!NOTE]
> Aplikasi ini belum diperiksa oleh Apple, jadi macOS memblokirnya saat pertama kali dibuka. Coba buka Firecrab satu kali. Lalu buka **Pengaturan Sistem** > **Privasi & Keamanan** dan pilih **Tetap Buka**.

## Sandbox pertama Anda

Sandbox adalah komputer Linux kecil yang berjalan di dalam komputer Anda.

1. Buka **Firecrab**, lalu pilih **Mulai penyiapan**.
2. Klik <kbd>+</kbd> di samping **Daftar sandbox**, lalu pilih distribusi Linux.
3. Pilih **Buat dan nyalakan**.
4. Pilih **Buka terminal**. Sekarang Anda bisa menggunakan Linux.

Ikuti petunjuk di [Langkah pertama](https://firecrab.dev/id/docs/start) dari awal hingga akhir. Panduan ini juga menjelaskan cara menggunakan aplikasi Linux, kontainer, dan AI.

## Dari terminal

Di Mac, satu perintah membuka shell Ubuntu. Saat pertama kali dijalankan, perintah ini membuatkan sandbox untuk Anda.

```sh
firecrab shell
```

Semua yang Anda ketik setelah `--` dijalankan sebagai satu perintah di dalam sandbox.

```sh
firecrab shell -- uname -a
```

Lihat juga [panduan shell](public-docs/guides/shell.md) dan [semua perintah](public-docs/reference/cli.md).

## Di server Linux

Perintah dan layanan bisa digunakan tanpa aplikasi. Keduanya bukan versi pratinjau. Server memerlukan systemd dan `/dev/kvm`. Jalankan penginstal sebagai pengguna biasa, tanpa `sudo`.

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

Setelah itu, buka dasbor di `http://127.0.0.1:5523/`. Di sana Anda bisa membuat microVM, jaringan, dan image, serta [menerapkan image kontainer sebagai layanan](public-docs/guides/microservices.md). Pasang versi baru dengan `sudo firecrab update --apply`.

Baca juga panduan [instalasi](public-docs/getting-started/installation.md), [dasbor](public-docs/guides/dashboard.md), [pengoperasian server](public-docs/guides/operations.md), dan [REST API](public-docs/reference/api.md).

## Cara kerjanya

Setiap sandbox adalah microVM [Firecracker](https://firecracker-microvm.github.io/) dengan kernel dan disk sendiri. Di Linux, Firecrab langsung memakai KVM. Di macOS dan Windows, Firecrab mengelola sistem Debian yang ringkas dan menjalankan sandbox di dalamnya.

![Linux menjalankan Firecrab secara langsung. macOS dan Windows menjalankannya di dalam sistem Debian yang dikelola Firecrab.](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>Logo Linux, Apple, dan Debian berasal dari simple-icons (CC0). Ikon roda gigi dari Lucide (ISC). Semua logo dan merek dagang adalah milik pemiliknya masing-masing.</sub>

Penjelasan lengkapnya ada di [panduan arsitektur](public-docs/reference/architecture.md).

## Batasan yang diketahui

- Aplikasi untuk Linux dan Windows masih dalam tahap pratinjau. Untuk rilis ini, aplikasi Windows dan jendela di Linux belum diuji di komputer fisik.
- Komputer Anda dan sandbox belum bisa berbagi folder.
- Firecrab membuka aplikasi Linux di jendela masing-masing. Aplikasi yang memerlukan X11 tidak bisa dibuka.
- Agen Antigravity, Cursor, dan Kimi tidak bisa dijalankan di Alpine.
- Beberapa agen AI membaca file atau menjalankan perintah tanpa bertanya. Di bagian “Izin”, aplikasi menandai tindakan ini dengan titik.
- `firecrab shell` hanya berfungsi di macOS dan hanya membuat sandbox Ubuntu.

[Lihat semua batasan](https://firecrab.dev/id/docs/known-limits)

## Dokumentasi

| | |
| --- | --- |
| [Langkah pertama](https://firecrab.dev/id/docs/start) | Dari instalasi hingga terminal pertama |
| [Perintah](https://firecrab.dev/id/docs/commands) | Perintah yang sering dipakai beserta videonya |
| [Isi sandbox](https://firecrab.dev/id/docs/sandbox) | Sandbox, kernel, jaringan, dan penyimpanan |
| [Izin AI](https://firecrab.dev/id/docs/ai) | Yang boleh dilakukan agen di dalam sandbox |
| [Panduan server dan API](public-docs/README.md) | Instalasi, pengoperasian, dan pemecahan masalah (bahasa Inggris) |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | Pertanyaan tentang kode sumber |

## Ikut berkontribusi

Anda bisa melaporkan masalah, memperbaiki dokumentasi, atau menyumbangkan kode. [CONTRIBUTING.md](CONTRIBUTING.md) menjelaskan cara menjalankan Firecrab dari kode sumber dan menguji perubahan.

Firecrab adalah perangkat lunak gratis dengan kode sumber terbuka. Lisensinya adalah [Apache License 2.0](LICENSE).
