<p align="center">
  <a href="https://firecrab.dev/ja/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>パソコンの中に、小さなLinux</strong><br>
  Linuxを選ぶと起動します。壊れたら削除して作り直せます。パソコンは元のままです。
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
  <a href="https://firecrab.dev/ja/"><img src="assets/readme/firecrab.en.gif" width="880" alt="Linuxを選び、ターミナルを開き、アプリとコンテナを起動し、サンドボックスの中のAIに作業を頼む動画"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/ja/">ウェブサイト</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">ダウンロード</a> ·
  <a href="https://firecrab.dev/ja/docs/">ドキュメント</a> ·
  <a href="CHANGELOG.md">変更履歴</a>
</p>

## できること

- **選ぶだけで起動**: 名前、CPU、メモリはFirecrabが決めます。数文字入力すると、候補のイメージがアイコン付きで並びます。
- **本物のLinux**: サンドボックスは、専用のカーネルを持つ小さなコンピュータです。ひとつが壊れても、ほかは動き続けます。
- **Mac、Windows、Linuxで同じ操作**: どのOSでも同じアプリとコマンドで同じLinuxを使えます。Windows版とLinux版はまだプレビュー段階です。
- **Linuxアプリも別ウインドウで**: サンドボックスのアプリをクリックすると、手元の画面にウインドウが開きます。
- **クリックでコンテナを起動**: Docker Hubのイメージをそのまま使えます。起動したらlocalhostのアドレスで開きます。
- **サンドボックスで働くAI**: CodexやClaudeに作業を頼めます。許可する操作は自分で決めます。それ以外の操作は実行前に確認を求められます。
- **ファイルは外のまま**: サンドボックスからは、写真も書類もパスワードも見えません。サンドボックスを削除しても、どれもそのまま残ります。
- **ウインドウ、ターミナル、ブラウザ**: 使いやすい画面で同じサンドボックスを見られます。SSHでサーバーに接続したときはターミナルを使えます。
- **つながりを図で確認**: ネットワークとストレージのつながりを、アプリの中の動く図で確認できます。

スケジュール、ネットワーク、ボリュームのほか、コマンドごとに短い使い方の動画もあります。アプリは18言語に対応しています。

## ダウンロード

| コンピュータ | 必要なもの | ファイル |
| --- | --- | --- |
| **Mac** | Apple M3以降、macOS 15以降 | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux（プレビュー）** | x86_64またはarm64、`/dev/kvm`。Debian 12、Ubuntu 24.04、Fedora 40以降 | [`.deb`または`.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows（プレビュー）** | IntelまたはAMD（x64）、WSL2、ハードウェア仮想化 | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

初回の起動時に、このコンピュータで使えるかどうかをアプリが確認します。ダウンロードしたファイルは[`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS)で確認してください。

> [!NOTE]
> このアプリはまだAppleの確認を受けていないため、macOSは最初の起動を止めます。Firecrabを一度開いてから、**システム設定** > **プライバシーとセキュリティ**で**このまま開く**を選んでください。

## 最初のサンドボックス

サンドボックスは、パソコンの中で動く小さなLinuxコンピュータです。

1. **Firecrab**を開き、**設定を開始**を押します。
2. **サンドボックス**の横の<kbd>+</kbd>を押し、Linuxを選びます。
3. **作成して起動**を押します。
4. **ターミナル**を押します。もうLinuxの中です。

手順の詳しい説明は[使い方ガイド](https://firecrab.dev/ja/docs/start)にあります。Linuxアプリ、コンテナ、AIの使い方もドキュメントで確認できます。

## ターミナルから使う

Macでは、コマンドひとつでUbuntuのシェルが開きます。初回はサンドボックスの作成から始まります。

```sh
firecrab shell
```

`--`の後ろに書いたコマンドは、サンドボックスの中で一度だけ実行されます。

```sh
firecrab shell -- uname -a
```

[シェルのガイド](public-docs/guides/shell.md)と[すべてのコマンド](public-docs/reference/cli.md)もご覧ください。

## Linuxサーバーで使う

アプリを入れずに、コマンドとサービスだけを使えます。こちらはプレビュー版ではありません。サーバーにはsystemdと`/dev/kvm`が必要です。`sudo`を付けず、通常のユーザーで実行してください。

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

インストールが終わったら、`http://127.0.0.1:5523/`でダッシュボードを開きます。microVM、ネットワーク、イメージを作成でき、[コンテナイメージをサービスとしてデプロイ](public-docs/guides/microservices.md)することもできます。新しいバージョンは`sudo firecrab update --apply`でインストールします。

関連ドキュメント: [インストール](public-docs/getting-started/installation.md)、[ダッシュボード](public-docs/guides/dashboard.md)、[運用](public-docs/guides/operations.md)、[REST API](public-docs/reference/api.md)

## 仕組み

サンドボックスは、専用のカーネルとディスクを持つ[Firecracker](https://firecracker-microvm.github.io/)のmicroVMです。LinuxではKVMを直接使います。macOSとWindowsでは、Firecrabが管理する小さなDebianの中でサンドボックスが動きます。

![LinuxではFirecrabが直接動き、macOSとWindowsでは管理されたDebianの中で動く](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>ロゴ: Linux、Apple、Debianはsimple-icons（CC0）、歯車のアイコンはLucide（ISC）。ロゴと商標はすべて各所有者に帰属します。</sub>

詳しくは[アーキテクチャのドキュメント](public-docs/reference/architecture.md)をご覧ください。

## 既知の制限

- Linux版とWindows版のアプリはまだプレビュー段階です。今回のリリースでは、Windows版アプリとLinux版のウインドウを実機でテストしていません。
- パソコンとサンドボックスの間でフォルダを共有することは、まだできません。
- X11が必要なLinuxプログラムは開けません。また、Linuxアプリのウインドウでは、日本語、韓国語、中国語などの入力メソッドをまだ使えません。
- `firecrab shell`を使えるのはmacOSだけです。作成できるサンドボックスはUbuntuだけです。

[既知の制限をすべて見る](https://firecrab.dev/ja/docs/known-limits)

## ドキュメント

| | |
| --- | --- |
| [使い方ガイド](https://firecrab.dev/ja/docs/start) | インストールから最初のターミナルまで |
| [コマンド](https://firecrab.dev/ja/docs/commands) | よく使うコマンドと使い方の動画 |
| [サンドボックスの仕組み](https://firecrab.dev/ja/docs/sandbox) | サンドボックス、カーネル、ネットワーク、ストレージ |
| [AIに許可する操作](https://firecrab.dev/ja/docs/ai) | サンドボックスの中でAIができること |
| [サーバーとAPIのガイド](public-docs/README.md) | インストール、運用、トラブルシューティング（英語） |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | ソースコードについての質問 |

## 開発に参加

不具合の報告、ドキュメント、コードのどれも歓迎します。ソースからの実行方法とテストの方法は[CONTRIBUTING.md](CONTRIBUTING.md)にあります。

Firecrabは無料のオープンソースソフトウェアです。ライセンスは[Apache License 2.0](LICENSE)です。
