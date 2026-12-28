<p align="center">
  <a href="https://firecrab.dev/ja/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>パソコンの中に、小さなLinux</strong><br>
  Linuxを選ぶと起動します。壊れたら削除して作り直せます。パソコンは元のままです。
</p>

<p align="center">
  <a href="https://github.com/SteelCrab/firecrab/releases/latest"><img alt="最新リリース" src="https://img.shields.io/github/v/release/SteelCrab/firecrab?color=e5432d"></a>
  <img alt="対応OS" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-22211d">
  <a href="LICENSE"><img alt="ライセンス" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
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
  <a href="https://firecrab.dev/ja/"><img src="assets/readme/firecrab.en.gif" width="880" alt="Linuxを選んでターミナルを開き、アプリやコンテナを起動して、サンドボックス内のAIエージェントに作業を頼む様子"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/ja/">ウェブサイト</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">ダウンロード</a> ·
  <a href="https://firecrab.dev/ja/docs/">ドキュメント</a> ·
  <a href="CHANGELOG.md">変更履歴</a>
</p>

## できること

- **選ぶだけで起動**。名前やCPU、メモリはFirecrabが自動で設定します。数文字入力すると、候補のイメージがアイコン付きで並びます。
- **本物のLinux**。サンドボックスは、専用のカーネルを持つ小さなコンピュータです。ひとつが壊れても、ほかは動き続けます。
- **あとから変更**。サンドボックスの名前、CPU、メモリ、ディスク、ネットワーク、ポートを編集できます。アイコンも選べます。
- **Mac、Windows、Linuxで同じ操作**。どのOSでも同じアプリとコマンドで同じLinuxを使えます。Windows版とLinux版はまだプレビュー段階です。
- **Linuxアプリも普通のウインドウで**。サンドボックスのアプリをクリックすると、手元の画面にウインドウが開きます。
- **アプリ内のターミナル**。サンドボックスをタブで開きます。別のターミナルアプリは不要です。
- **クリックでコンテナを起動**。Docker Hubのイメージをそのまま使えます。起動したらlocalhostのアドレスで開きます。
- **サンドボックスで働くAI**。Codex、Claude、Cursor、GitHub Copilotなどのプロバイダーにログインします。チャットでモデルを選びます。エージェントが作業中でも、そのサンドボックスを使えます。エージェントに何を許可するかは自分で決められます。
- **SSH キー**。アプリでキーを作れます。[サンドボックスに接続](public-docs/guides/ssh-keys.md)するときと、サンドボックスからGitHubに接続するときは別々のキーを使います。
- **アプリ内でアップデート**。Firecrabが新しいバージョンをお知らせします。「アップデート」を選ぶとインストールが始まります。新機能を一つずつ短い動画で紹介します。
- **ファイルはサンドボックスの外に**。サンドボックスからは、写真も書類もパスワードも見えません。サンドボックスを削除しても、どれもそのまま残ります。
- **ウインドウ、ターミナル、ブラウザ**。使いやすい画面で同じサンドボックスを見られます。SSHでサーバーに接続したときは、ターミナル画面で操作できます。
- **構成がひと目でわかる**。ネットワークとストレージがどうつながっているかを、アプリ内のアニメーションで確認できます。

スケジュール、ネットワーク、ボリュームも管理できます。各コマンドの使い方を紹介する短い動画もあります。アプリは18言語に対応しています。

## ダウンロード

| コンピュータ | システム要件 | ファイル |
| --- | --- | --- |
| **Mac** | Apple M3以降、macOS 15以降 | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux（プレビュー）** | `/dev/kvm`にアクセスできるx86_64またはarm64。Debian 12、Ubuntu 24.04、Fedora 40以降 | [`.deb`または`.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows（プレビュー）** | IntelまたはAMD（x64）、WSL2、ハードウェア仮想化 | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

初回起動時に、パソコンが要件を満たしているかどうかをアプリが確認します。ダウンロードしたファイルは[`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS)で確認してください。

> [!NOTE]
> このバージョンはまだAppleの確認を受けていないため、初回はmacOSによって起動がブロックされます。まずFirecrabを一度開いてみてください。その後、「**システム設定**」>「**プライバシーとセキュリティ**」で「**このまま開く**」を選んでください。

## 最初のサンドボックス

サンドボックスは、パソコンの中で動く小さなLinuxコンピュータです。

1. **Firecrab**を開き、「**設定を開始**」をクリックします。
2. 「**サンドボックス**」の横にある<kbd>+</kbd>をクリックし、Linuxを選びます。
3. 「**作成して起動**」をクリックします。
4. 「**ターミナル**」をクリックします。これでLinuxを使えます。

[使い方ガイド](https://firecrab.dev/ja/docs/start)では、手順を一つずつ紹介しています。Linuxアプリやコンテナ、AIの使い方もわかります。

## ターミナルから使う

Macでは、コマンドひとつでUbuntuのシェルが開きます。初回はFirecrabがサンドボックスを作成します。

```sh
firecrab shell
```

`--`の後に入力した内容は、サンドボックスの中でひとつのコマンドとして実行されます。

```sh
firecrab shell -- uname -a
```

[シェルのガイド](public-docs/guides/shell.md)と[すべてのコマンド](public-docs/reference/cli.md)もご覧ください。

## Linuxサーバーで使う

アプリを入れずに、コマンドとサービスだけを使えます。こちらはプレビュー版ではありません。サーバーにはsystemdと`/dev/kvm`が必要です。一般ユーザーとして、`sudo`を付けずにインストーラーを実行してください。

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

インストールが終わったら、`http://127.0.0.1:5523/`でダッシュボードを開きます。microVM、ネットワーク、イメージを作成でき、[コンテナイメージをサービスとしてデプロイ](public-docs/guides/microservices.md)することもできます。新しいバージョンは`sudo firecrab update --apply`でインストールします。

[インストール](public-docs/getting-started/installation.md)、[ダッシュボード](public-docs/guides/dashboard.md)、[運用](public-docs/guides/operations.md)、[REST API](public-docs/reference/api.md)のガイドもご覧ください。

## 仕組み

サンドボックスは、専用のカーネルとディスクを持つ[Firecracker](https://firecracker-microvm.github.io/)のmicroVMです。LinuxではKVMを直接使います。macOSとWindowsでは、Firecrabが管理する軽量なDebian環境でサンドボックスが動きます。

![LinuxではFirecrabが直接動き、macOSとWindowsではFirecrabが管理するDebianの中で動く](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>Linux、Apple、Debianのロゴはsimple-icons（CC0）、歯車のアイコンはLucide（ISC）のものです。ロゴと商標はすべて各所有者に帰属します。</sub>

詳しくは[アーキテクチャのドキュメント](public-docs/reference/architecture.md)をご覧ください。

## 既知の制限

- Linux版とWindows版のアプリはまだプレビュー段階です。今回のリリースでは、Windows版アプリとLinux版のウインドウを実機でテストしていません。
- パソコンとサンドボックスの間では、まだフォルダーを共有できません。
- Linuxアプリは個別のウインドウで開きます。X11が必要なアプリは開けません。
- AlpineではAntigravity、Cursor、Kimiのエージェントを実行できません。
- 一部のAIエージェントは、確認せずにファイルを読んだりコマンドを実行したりします。アプリの「権限」では、こうした操作に印が付きます。
- `firecrab shell`を使えるのはmacOSだけです。作成できるサンドボックスはUbuntuだけです。

[既知の制限をすべて見る](https://firecrab.dev/ja/docs/known-limits)

## ドキュメント

| | |
| --- | --- |
| [使い方ガイド](https://firecrab.dev/ja/docs/start) | インストールからターミナルを開くまで |
| [コマンド](https://firecrab.dev/ja/docs/commands) | よく使うコマンドと使い方の動画 |
| [サンドボックスの仕組み](https://firecrab.dev/ja/docs/sandbox) | サンドボックス、カーネル、ネットワーク、ストレージ |
| [AIに許可する操作](https://firecrab.dev/ja/docs/ai) | サンドボックス内でエージェントに許可される操作 |
| [サーバーとAPIのガイド](public-docs/README.md) | インストール、運用、トラブルシューティング（英語） |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | ソースコードについての質問 |

## 開発に参加

不具合の報告やドキュメントの改善、コードの提供を歓迎します。ソースコードからFirecrabを実行する方法と変更をテストする方法は[CONTRIBUTING.md](CONTRIBUTING.md)にあります。

Firecrabは無料のオープンソースソフトウェアです。ライセンスは[Apache License 2.0](LICENSE)です。
